import { STUDIO_API_RULE } from './studio-diagnostics.mjs';
import { PLUGIN_RULE } from './plugins.mjs';
// ai.mjs
// Orkestrator chat AI: provider, tool loop, riwayat, dan event streaming.
// Mode direct menerapkan perubahan langsung; mode review menahan usulan yang didukung.

// Built-in AI agent: chat with any provider/model, using the same Studio tools the CLIs get over MCP.
// Mode direct dapat menerapkan perubahan langsung; mode review memakai usulan Changes.
import fs from 'node:fs';
import path from 'node:path';
import { atomic, readJSON, check, text, safeId, id } from './store.mjs';
import { CATALOG, findProvider, listModels, streamTurn, PDF_PROVIDERS, EFFORTS, OUTPUTS } from './providers.mjs';
import { TOOLS, callTool, SAVE_SKILL_RULE, cleanTasks } from './tools.mjs';
import { shortDescription } from './skills.mjs';
import { RobloxMCP, SCRIPT_READ_RANGE_RULE } from './robloxmcp.mjs';
import { BUILD_RULES, withBuildKit } from './buildkit.mjs';
import { projectMemory, repoRules } from './memory.mjs';
// Rule order: global (all places) → AGENTS.md of the Rojo repo → documents pinned in this place (strongest).
export function memoryRules(memory) {
  return [
    memory.global ? `User's global rules (all places; a place's own rules win when they conflict):\n${memory.global}` : '',
    memory.repo?.content ? `${memory.repo.file} from this place's Rojo project (${memory.repo.folder}); follow it for code style and structure:\n${memory.repo.content}` : '',
    ...(memory.pinned || []).map(doc => `Project rules from ${doc.name} (always follow):\n${doc.content}`),
  ].filter(Boolean);
}
import { AGENT_WORKFLOW, agentMemory } from './agent-context.mjs';
import { MODES, preview, planAllowed, gated } from './permissions.mjs';
import { agentAllows } from './agents.mjs';
import { hookNotes } from './hooks.mjs';
import { changeDiff, statLabel } from './diff.mjs';
import { normalizePrompts, mergeCommands, expandCommand, parseSlash, initPrompt, BUILTIN_COMMANDS } from './commands.mjs';
import { contextWindow, contextStatus, measureContext, AUTO_COMPACT_AT, turnCut, COMPACT_SYSTEM, compactRequest, applySummary, shortenCurrent,
  chatStats, branchMessages, chatMarkdown, exportName, searchChat, composeMentions, MAX_MENTIONS } from './context.mjs';

const DEFAULT_MAX_STEPS = 60;
export const DEFAULT_PROMPTS = [
  { label: 'Cari & perbaiki bug', text: 'Cari bug di {script} lalu perbaiki.' },
  { label: 'Rapikan script', text: 'Rapikan dan sederhanakan {script} tanpa mengubah perilakunya.' },
  { label: 'Amankan Remote', text: 'Periksa handler Remote di {script}: validasi semua input dari client, batasi frekuensi panggilan, cek jarak/kepemilikan. Perbaiki yang berbahaya.' },
  { label: 'Optimasi performa', text: 'Kurangi beban {script}: hindari loop tiap frame yang tidak perlu, cache referensi, putuskan koneksi yang tidak dipakai.' },
  { label: 'UI ramah HP', text: 'Sesuaikan UI yang dibuat {script} supaya nyaman di layar HP (skala, ukuran tombol, safe area).' },
  { label: 'Komentar singkat', text: 'Tambahkan komentar singkat di bagian penting {script}.' },
];
// Used when the user turns on Auto-test (AI tab) — also written into the CLI instruction files.
// Screenshots cost ~1-2k tokens each, so they are taken on request (or once after a visual build with Auto-test on).
export const SCREENSHOT_RULE = autoTest => [
  'Screenshots: roblox_screen_capture returns an image of the Studio viewport that you can see. Take one when the user asks you to look or check visually ("lihat", "screenshot", "cek tampilannya", "gimana hasilnya").',
  'Visual review of 3D builds (models, buildings, maps): after the main structure and again after the details, take a screenshot from a diagonal view (camera_position/look_at_position framing the whole build) and judge it like an art director — silhouette, proportions against the request or reference, detail density, colours, gaps or floating bits — then fix what looks weak. Up to 4 screenshots per build.',
  autoTest ? 'Auto-test is ON: also take one screenshot after UI changes.' : 'For non-visual tasks take screenshots only when asked.',
].join(' ');
export const AUTO_TEST = 'Auto-test is ON: after you create or change scripts, verify them before reporting — start a playtest (roblox_start_stop_play is_start=true), wait a few seconds, read roblox_get_console_output, then stop the playtest (is_start=false). If the output shows errors caused by your change, fix them and test again (at most 2 rounds). Report "Tested: no errors" or the error that remains. Skip testing for builds without scripts.';
const MAX_TOOL_RESULT = 20000;
const MAX_EVENTS = 6000;
// Kartu persetujuan yang tidak dijawab dianggap ditolak setelah 15 menit, supaya jawaban tidak menggantung selamanya.
const APPROVAL_TIMEOUT = 15 * 60000;
// Pesan yang diketik saat AI masih menjawab menunggu di antrean (per chat) dan dikirim otomatis sesudahnya.
const MAX_QUEUE = 10;
const AGENT_REPORT_MAX = 12000;
export const DOCS_RULE = 'Roblox docs: when you are not sure an engine API exists or how it behaves (class, method, property, event, enum, datatype, library), or the user asks about an error or a how-to, read it before writing code: read_roblox_doc("TweenService:Create"), read_roblox_doc("Enum.Material"), or search_roblox_docs("words") for pages and DevForum topics. The official reference wins over DevForum posts and over memory.';
// Tool offered to the main agent only (sub-agents cannot delegate further).
export function delegateTool(agents) {
  return { name: 'delegate', description: [
    'Hand one self-contained task to a sub-agent. It works with its own context (it does not see this chat) and returns a short report, so long reading or building does not fill this conversation.',
    'Use it for: reading/mapping many scripts of a large place, a code or security review, or a long self-contained build. Do not use it for a single lookup you can do in one or two tool calls.',
    'Write the task completely: what to do, where, constraints the user gave, and what the report must contain. Its changes follow the same mode, permissions and hooks as yours.',
    `Sub-agents:\n${agents.map(a => `- ${a.id} (${a.access === 'write' ? 'can change the place' : 'read-only'}): ${a.description}`).join('\n')}`,
  ].join(' '), inputSchema: { type: 'object', properties: {
    agent: { type: 'string', enum: agents.map(a => a.id), description: 'Sub-agent id' },
    task: { type: 'string', description: 'The complete task for the sub-agent, in the user\'s language' },
    context: { type: 'string', description: 'Optional facts from this chat the sub-agent needs (paths, decisions, the user\'s constraints)' },
  }, required: ['agent', 'task'], additionalProperties: false }, annotations: { readOnlyHint: true } };
}
// The panel shows Indonesian labels; the AI names them the way the user sees them.
export const PANEL_LABELS = 'Panel labels: the modes are shown as Langsung (Direct), Tinjau (Review) and Rencana (Plan), and the plan buttons as "Jalankan rencana". The built-in sub-agents are Penjelajah, Peninjau and Pembangun. Use these labels when you point the user to a mode, button or sub-agent.';
export const PLAN_RULE = [
  'Plan mode is ON: you may only read (project_tree, read_script, search_scripts, get_context, read_doc, screenshots and other read-only tools). Do not change the place, run code or stage changes — those tools are not available.',
  'Investigate what the request needs, then answer with a concrete plan in Markdown: a one-line goal, the scripts/instances to create or change (exact paths), numbered steps in build order, risks or open questions, and how to test it.',
  'The user reviews the plan and presses "Jalankan rencana" (Run plan), which switches to Direct or Review mode and asks you to carry it out. Do not say you have done any of it.',
].join(' ');

export class AI {
  constructor(app, options = {}) {
    this.app = app; this.runs = new Map(); this.queues = new Map(); this.fetch = options.fetch || fetch;
    this.studio = options.studio || new RobloxMCP();
    const maxSteps = Number(process.env.PRONESIA_AI_MAX_STEPS);
    this.maxSteps = Number.isSafeInteger(maxSteps) && maxSteps > 0 ? maxSteps : DEFAULT_MAX_STEPS;
  }
  // 'direct' = the AI builds/edits right away (Studio Undo reverts); 'review' = edits wait in the Changes tab;
  // 'plan' = read-only: the AI investigates and writes a plan, then the user runs it in Direct or Review.
  mode() { const value = this.config().defaults?.mode; return MODES.includes(value) ? value : 'direct'; }
  setMode(mode) {
    check(MODES.includes(mode), 'Mode must be direct, review or plan');
    const config = this.config(); config.defaults = { ...(config.defaults || {}), mode }; this.save(config); return { mode };
  }

  // Quick prompts (AI tab), each also a /command. {script} = the script open in Studio, {selection} = the selected
  // instances, {args} = text typed after the command. Global prompts live in ai.json; project prompts in the place.
  prompts() { return normalizePrompts(this.config().prompts || DEFAULT_PROMPTS); }
  savePrompts(list) {
    check(Array.isArray(list) && list.length <= 40, 'Up to 40 prompts');
    const clean = normalizePrompts(list);
    const config = this.config(); config.prompts = clean; this.save(config); return clean;
  }
  projectPrompts(project) { return normalizePrompts(this.app.store.state(project).prompts || []); }
  saveProjectPrompts(project, list) {
    check(Array.isArray(list) && list.length <= 40, 'Up to 40 prompts');
    const clean = normalizePrompts(list);
    this.app.store.update(project, s => { s.prompts = clean; s.promptsAt = new Date().toISOString(); });
    this.app.wake(true); // the plugin copies them into the map, like docs
    return clean;
  }
  commands(project) { return { builtin: BUILTIN_COMMANDS, prompts: mergeCommands(this.prompts(), this.projectPrompts(project)) }; }
  expand(project, { text: input, script, selection }) {
    text(input, 60000);
    const slash = parseSlash(input);
    if (slash?.name === 'init') {
      const content = this.app.store.document(project);
      const fresh = /^# ProNesiaCLI Project\s+## Architecture\s+Describe the systems/.test(content) && content.length < 600;
      return { command: 'init', label: 'Init', scope: 'builtin', message: initPrompt({ focus: slash.args, mode: this.mode(), repo: repoRules(this.app, project), hasDocument: !fresh }) };
    }
    return expandCommand(mergeCommands(this.prompts(), this.projectPrompts(project)), input,
      { script: typeof script === 'string' ? script.slice(0, 500) : '', selection: typeof selection === 'string' ? selection.slice(0, 4000) : '' });
  }
  // Auto-compact (default on): an answer starts by summarising older messages when the context is ~80% full.
  autoCompact() { return this.config().defaults?.autoCompact !== false; }
  setAutoCompact(enabled) {
    const config = this.config(); config.defaults = { ...(config.defaults || {}), autoCompact: enabled === true }; this.save(config);
    return { autoCompact: enabled === true };
  }
  windowInfo(providerId, model) { return contextWindow(providerId, model, this.config().contextWindows || {}); }
  // Ukuran konteks yang diketik pengguna untuk satu model (0 = kembali ke perkiraan).
  setContextWindow(providerId, model, size) {
    check(findProvider(providerId), 'Unknown provider'); text(model, 300);
    const value = Number(size || 0);
    check(value === 0 || (Number.isSafeInteger(value) && value >= 1000 && value <= 10000000), 'Context size must be 1000 to 10000000 tokens (0 = estimate)');
    const config = this.config(); config.contextWindows ||= {};
    if (value) config.contextWindows[`${providerId}|${model}`] = value; else delete config.contextWindows[`${providerId}|${model}`];
    this.save(config); return this.windowInfo(providerId, model);
  }
  context(chat, providerId = chat.provider, model = chat.model) {
    return contextStatus(chat, this.windowInfo(providerId, model));
  }
  autoTest() { return this.config().defaults?.autoTest === true; }
  // Reasoning effort for models that support it (Claude thinking, OpenAI/Gemini reasoning_effort). Default medium.
  effort() { const value = this.config().defaults?.effort; return EFFORTS.includes(value) ? value : 'medium'; }
  // Max output per step (default | 32k | 64k | 128k). Default 32k.
  output() { const value = this.config().defaults?.output; return Object.hasOwn(OUTPUTS, value) ? value : '32k'; }
  setOutput(output) {
    check(Object.hasOwn(OUTPUTS, output), 'Output must be default, 32k, 64k or 128k');
    const config = this.config(); config.defaults = { ...(config.defaults || {}), output }; this.save(config); return { output };
  }
  setEffort(effort) {
    check(EFFORTS.includes(effort), 'Effort must be off, low, medium or high');
    const config = this.config(); config.defaults = { ...(config.defaults || {}), effort }; this.save(config); return { effort };
  }
  setAutoTest(enabled) {
    const config = this.config(); config.defaults = { ...(config.defaults || {}), autoTest: enabled === true }; this.save(config);
    return { autoTest: enabled === true };
  }

  // Provider settings
  file() { return path.join(this.app.store.root, 'ai.json'); }
  config() { return readJSON(this.file(), { providers: {}, defaults: {} }); }
  save(config) { atomic(this.file(), JSON.stringify(config, null, 2)); }
  providers() {
    const config = this.config();
    return {
      defaults: { ...(config.defaults || {}), mode: this.mode(), autoTest: this.autoTest(), effort: this.effort(), output: this.output(), autoCompact: this.autoCompact() }, studioMcp: this.studio.available(),
      providers: CATALOG.map(p => {
        const c = config.providers[p.id] || {};
        return { id: p.id, name: p.name, needsKey: p.needsKey, keyUrl: p.keyUrl || null, baseUrl: c.baseUrl || p.baseUrl,
          hasKey: !!c.apiKey, keyHint: c.apiKey ? '••••' + c.apiKey.slice(-4) : '', models: c.models || [], modelsAt: c.modelsAt || null,
          ready: !!(c.apiKey || !p.needsKey) && !!(c.baseUrl || p.baseUrl) };
      }),
    };
  }
  setProvider(providerId, { apiKey, baseUrl, clearKey }) {
    const provider = findProvider(providerId); check(provider, 'Unknown provider');
    const config = this.config(); const row = config.providers[providerId] ||= {};
    if (clearKey) delete row.apiKey;
    if (typeof apiKey === 'string' && apiKey.trim()) row.apiKey = text(apiKey.trim(), 500);
    if (typeof baseUrl === 'string') {
      const value = baseUrl.trim().replace(/\/+$/, '');
      check(value === '' || /^https?:\/\/[^\s]+$/.test(value), 'Base URL must start with http:// or https://');
      if (value && value !== provider.baseUrl) row.baseUrl = value; else delete row.baseUrl;
    }
    this.save(config); return this.providers();
  }
  async models(providerId, refresh) {
    const provider = findProvider(providerId); check(provider, 'Unknown provider');
    const config = this.config(); const row = config.providers[providerId] ||= {};
    if (refresh || !row.models?.length) {
      row.models = await listModels(provider, row, this.fetch); row.modelsAt = new Date().toISOString(); this.save(config);
    }
    return { models: row.models };
  }
  setDefaults(providerId, model) {
    check(findProvider(providerId), 'Unknown provider'); text(model, 300);
    const config = this.config(); config.defaults = { ...(config.defaults || {}), provider: providerId, model }; this.save(config);
    return { saved: true };
  }

  // Chats
  folder(project) { const dir = path.join(this.app.store.project(project), 'chats'); fs.mkdirSync(dir, { recursive: true }); return dir; }
  load(project, chatId) {
    const file = path.join(this.folder(project), `${safeId(chatId)}.json`); check(fs.existsSync(file), 'Chat not found');
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  }
  store(project, chat) { chat.updatedAt = new Date().toISOString(); atomic(path.join(this.folder(project), `${chat.id}.json`), JSON.stringify(chat)); }
  list(project) {
    const rows = [];
    for (const name of fs.readdirSync(this.folder(project))) {
      if (!name.endsWith('.json')) continue;
      try {
        const chat = JSON.parse(fs.readFileSync(path.join(this.folder(project), name), 'utf8'));
        rows.push({ id: chat.id, title: chat.title, updatedAt: chat.updatedAt, provider: chat.provider, model: chat.model,
          running: [...this.runs.values()].some(r => r.chatId === chat.id && r.status === 'running') });
      } catch { /* skip damaged file */ }
    }
    return rows.sort((a, b) => String(b.updatedAt).localeCompare(String(a.updatedAt))).slice(0, 100);
  }
  remove(project, chatId) {
    this.cancel(project, chatId); this.queues.delete(this.queueKey(project, chatId));
    const file = path.join(this.folder(project), `${safeId(chatId)}.json`); if (fs.existsSync(file)) fs.rmSync(file);
    const archive = this.archiveFile(project, chatId); if (fs.existsSync(archive)) fs.rmSync(archive);
    return { removed: true };
  }
  // Pesan yang sudah diringkas (compact) disimpan utuh di <id>.archive.jsonl untuk ekspor dan statistik.
  archiveFile(project, chatId) { return path.join(this.folder(project), `${safeId(chatId)}.archive.jsonl`); }
  archived(project, chatId) {
    const file = this.archiveFile(project, chatId); if (!fs.existsSync(file)) return [];
    const rows = [];
    for (const line of fs.readFileSync(file, 'utf8').split('\n')) { if (!line.trim()) continue; try { rows.push(JSON.parse(line)); } catch { /* skip damaged line */ } }
    return rows;
  }
  archive(project, chatId, messages) {
    const lines = messages.filter(m => !m.compact).map(m => { const copy = { ...m }; delete copy.images; delete copy.docs; delete copy.thinking; return JSON.stringify(copy); });
    if (lines.length) fs.appendFileSync(this.archiveFile(project, chatId), lines.join('\n') + '\n');
  }
  running(chatId) { return [...this.runs.values()].some(r => r.chatId === chatId && r.status === 'running'); }

  // Sessions: rename, search, branch, export to a doc, stats.
  rename(project, chatId, title) {
    const clean = text(title, 200).replace(/\s+/g, ' ').trim().slice(0, 80); check(clean, 'Type a title');
    const chat = this.load(project, chatId); chat.title = clean; chat.renamed = true; this.store(project, chat);
    return { id: chat.id, title: chat.title };
  }
  search(project, query) {
    const q = text(query, 200).trim(); check(q.length >= 2, 'Type at least 2 characters');
    const rows = [];
    for (const name of fs.readdirSync(this.folder(project))) {
      if (!name.endsWith('.json')) continue;
      try {
        const chat = JSON.parse(fs.readFileSync(path.join(this.folder(project), name), 'utf8'));
        const found = searchChat(chat, q);
        if (found) rows.push({ id: chat.id, title: chat.title, updatedAt: chat.updatedAt, provider: chat.provider, model: chat.model, ...found });
      } catch { /* skip damaged file */ }
    }
    return { query: q, chats: rows.sort((a, b) => String(b.updatedAt).localeCompare(String(a.updatedAt))).slice(0, 50) };
  }
  // Branch: a new chat with everything up to the end of the answer that holds message `index` (default: all).
  branch(project, { chatId, index }) {
    const chat = this.load(project, chatId);
    const at = index === undefined || index === null ? chat.messages.length - 1 : Number(index);
    const messages = branchMessages(chat.messages, at); check(messages && messages.length, 'Pick a message to branch from');
    const copy = { id: id(), title: `${chat.title || 'Chat'} (branch)`.slice(0, 80), createdAt: new Date().toISOString(), provider: chat.provider, model: chat.model,
      branchOf: { chatId: chat.id, index: at }, messages };
    this.store(project, copy);
    return { chatId: copy.id, title: copy.title, messages: messages.length };
  }
  exportChat(project, { chatId, name }) {
    const chat = this.load(project, chatId);
    const doc = this.app.store.uniqueDocName(project, exportName(chat.title, typeof name === 'string' ? name.slice(0, 80) : ''));
    const saved = this.app.store.saveDoc(project, doc, chatMarkdown(chat, this.archived(project, chat.id)).slice(0, 500000));
    this.app.wake(true);
    return { name: saved };
  }
  stats(project, chatId) {
    const chat = this.load(project, chatId);
    return { id: chat.id, title: chat.title, provider: chat.provider, model: chat.model, ...chatStats(chat, this.archived(project, chat.id)), context: this.context(chat) };
  }
  // Messages as the panel shows them (tool results are summarised).
  view(chat, project = null) {
    return { id: chat.id, title: chat.title, provider: chat.provider, model: chat.model,
      permissions: chat.permissions || {}, context: chat.provider && chat.model ? this.context(chat) : null, queue: project ? this.queueView(project, chat.id) : [],
      branchOf: chat.branchOf || null,
      messages: chat.messages.map(m => m.role === 'tool' ? { role: 'tool', name: m.name, summary: m.summary || '', shots: m.shots || null, tasks: m.tasks || null, error: m.content?.startsWith('Error:') ? m.content.slice(0, 4000) : null,
        diff: m.diff || null, approval: m.approval || null }
        : m.role === 'assistant' ? { role: 'assistant', content: m.content || '', tools: (m.toolCalls || []).map(c => ({ name: c.name, args: c.args })), usage: m.usage || null,
          undo: m.undo || null, undone: m.undone === true, mode: m.mode || null, compact: m.compact ? true : undefined }
        : { role: m.role, content: m.display ?? m.content, attachments: m.attachments || null, mentions: m.mentions || null, compact: m.compact ? true : undefined }) };
  }

  // Agent run
  // options (pronesia ask only): headless { allow:Set, allowWrites }, forceMode, titlePrefix.
  send(project, session, { chatId, message, provider: providerId, model, attachments = [], mentions = [] }, options = {}) {
    if (message == null) message = '';
    text(message, 60000);
    check(Array.isArray(attachments), 'Invalid attachments');
    check(Array.isArray(mentions) && mentions.length <= MAX_MENTIONS, `Up to ${MAX_MENTIONS} @ mentions per message`);
    check(message.trim() || attachments.length || mentions.length, 'Type a message first');
    const provider = findProvider(providerId); check(provider, 'Choose an AI provider');
    check(typeof model === 'string' && model.trim(), 'Choose a model');
    let chat;
    if (chatId) {
      chat = this.load(project, chatId);
      // Still answering: the message waits in the queue and is sent when the answer is done.
      if (this.running(chat.id)) return this.enqueue(project, chat, { message, provider: providerId, model, attachments, mentions });
    }
    // Attached reference files: text inlined into the message, images/PDFs shown to the model (vision / PDF input).
    const composed = attachments.length ? this.app.attachments.compose(project, attachments, message) : null;
    // @-mentions: scripts, instances, docs and skills the user picked, added as context after the message.
    const mention = composeMentions(mentions, { readDoc: name => this.app.store.readDoc(project, name), readSkill: name => this.app.skills.read(project, name) });
    if (!chat) {
      const title = message.trim() || composed?.attachments.map(a => a.name).join(', ') || mention.names.join(', ') || 'New chat';
      chat = { id: id(), title: `${options.titlePrefix || ''}${title.replace(/\s+/g, ' ')}`.slice(0, 60), createdAt: new Date().toISOString(), messages: [] };
    }
    chat.provider = providerId; chat.model = model;
    closeToolCalls(chat.messages);
    if (freezeHistory(chat.messages) && chat.context) chat.context.stale = true;
    // Thinking blocks are only needed inside one answer's tool loop; older ones are dropped by the API anyway.
    for (const m of chat.messages) if (m.thinking) delete m.thinking;
    // Screenshots are sent once (they cost ~1-2k tokens each); later turns keep only a note.
    for (const m of chat.messages) if (m.images && m.role !== 'user') { delete m.images; m.content += '\n(screenshot from an earlier step — take a new one if you need to see the place again)'; }
    // Reference images/PDFs the user attached stay visible for their 2 most recent messages with attachments.
    const withMedia = chat.messages.filter(m => m.role === 'user' && (m.images || m.docs));
    for (const m of withMedia.slice(0, -1)) {
      delete m.images; delete m.docs;
      m.content += '\n(reference images/PDFs attached earlier are no longer shown — ask the user to attach them again if you need them)';
    }
    const mentioned = mention.block ? { mentions: mention.names } : {};
    chat.messages.push(composed
      ? { role: 'user', content: composed.content + mention.block, display: composed.display, attachments: composed.attachments, ...mentioned,
        ...(composed.images.length ? { images: composed.images } : {}), ...(composed.docs.length ? { docs: composed.docs } : {}) }
      : mention.block ? { role: 'user', content: (message.trim() || 'Use the context below.') + mention.block, display: message, ...mentioned }
      : { role: 'user', content: message });
    this.store(project, chat);
    const run = { id: id(), chatId: chat.id, project, session, status: 'running', events: [], seq: 0, abort: new AbortController(),
      ...(options.headless ? { headless: options.headless } : {}), ...(MODES.includes(options.forceMode) ? { forceMode: options.forceMode } : {}) };
    this.runs.set(run.id, run);
    for (const [key, old] of this.runs) if (this.runs.size > 50 && old.status !== 'running') this.runs.delete(key);
    void this.loop(run, chat, provider, model);
    return { chatId: chat.id, runId: run.id, title: chat.title };
  }

  // Antrean pesan per chat (hanya di memori bridge: bridge restart = antrean kosong, panel menampilkan ulang dari view).
  queueKey(project, chatId) { return `${project}\u0000${chatId}`; }
  queueView(project, chatId) {
    return (this.queues.get(this.queueKey(project, chatId)) || []).map(item => ({ id: item.id, message: item.message.slice(0, 300),
      attachments: item.attachments.length, mentions: item.mentions.length, at: item.at }));
  }
  enqueue(project, chat, item) {
    const key = this.queueKey(project, chat.id); const list = this.queues.get(key) || [];
    check(list.length < MAX_QUEUE, `Up to ${MAX_QUEUE} messages can wait — send the rest after this answer`);
    const entry = { id: id(), at: new Date().toISOString(), ...item };
    list.push(entry); this.queues.set(key, list);
    const run = this.latestRun(project, chat.id); if (run) this.emit(run, { kind: 'queue', items: this.queueView(project, chat.id) });
    return { chatId: chat.id, queued: true, queueId: entry.id, position: list.length, title: chat.title };
  }
  unqueue(project, chatId, queueId) {
    const key = this.queueKey(project, chatId); const list = this.queues.get(key) || [];
    const keep = typeof queueId === 'string' && queueId ? list.filter(item => item.id !== queueId) : [];
    const removed = list.filter(item => !keep.includes(item));
    if (keep.length) this.queues.set(key, keep); else this.queues.delete(key);
    const run = this.latestRun(project, chatId); if (run && removed.length) this.emit(run, { kind: 'queue', items: this.queueView(project, chatId) });
    return { queue: this.queueView(project, chatId), removed: removed.map(item => ({ id: item.id, message: item.message })) };
  }
  // An answer ended. Completed: the done event names the next queued message; the panel sends it with /ai/queue/send once
  // it has set up its undo tracking, so every answer keeps its own undo record. Stopped or failed: the queue is handed back
  // to the panel (dropped) so the text is not lost and nothing runs after a Stop.
  afterRun(run) {
    if (run.status !== 'completed') {
      const dropped = this.unqueue(run.project, run.chatId).removed;
      return dropped.length ? { dropped } : {};
    }
    const list = this.queues.get(this.queueKey(run.project, run.chatId)) || [];
    if (!list.length) return {};
    return { next: { queueId: list[0].id, message: list[0].message }, queue: this.queueView(run.project, run.chatId) };
  }
  // Sends one waiting message (the first one when queueId is empty) as a normal answer.
  sendQueued(project, session, { chatId, queueId }) {
    const chat = this.load(project, chatId); check(!this.running(chat.id), 'An answer is still running — the message stays in the queue');
    const key = this.queueKey(project, chat.id); const list = this.queues.get(key) || [];
    const index = typeof queueId === 'string' && queueId ? list.findIndex(item => item.id === queueId) : 0;
    check(index >= 0 && list[index], 'That message is no longer in the queue');
    const [queued] = list.splice(index, 1); if (!list.length) this.queues.delete(key);
    const { id: sentId, at, ...body } = queued;
    try {
      const started = this.send(project, session, { ...body, chatId: chat.id });
      return { ...started, queueId: sentId, message: queued.message, queue: this.queueView(project, chat.id) };
    } catch (error) {
      list.splice(index, 0, queued); this.queues.set(key, list);
      throw error;
    }
  }

  // /compact: summarise everything before the latest turn with the chat's model (runs like an answer, with events).
  compact(project, session, { chatId, provider: providerId, model, instructions = '' }) {
    const chat = this.load(project, chatId); check(!this.running(chat.id), 'Wait for the answer to finish, then compact');
    const provider = findProvider(providerId || chat.provider); check(provider, 'Choose an AI provider');
    const useModel = typeof model === 'string' && model.trim() ? model : chat.model; check(useModel, 'Choose a model');
    text(instructions || '', 2000);
    const cut = turnCut(chat.messages, 1);
    check(chat.messages.slice(0, cut).some(m => !m.compact), 'Nothing to compact yet — the chat has only one turn');
    const run = { id: id(), chatId: chat.id, project, session, status: 'running', events: [], seq: 0, abort: new AbortController(), compacting: true };
    this.runs.set(run.id, run);
    void (async () => {
      try {
        this.emit(run, { kind: 'status', state: 'compacting' });
        const result = await this.summarize(run, chat, provider, this.config().providers[provider.id] || {}, useModel, cut, instructions);
        run.status = 'completed';
        this.emit(run, { kind: 'compacted', count: result.count, summary: result.summary, context: this.context(chat) });
        this.emit(run, { kind: 'done', compacted: true, context: this.context(chat), ...this.afterRun(run) });
      } catch (error) {
        const aborted = error.name === 'AbortError' || run.abort.signal.aborted;
        run.status = aborted ? 'cancelled' : 'failed';
        const tail = this.afterRun(run);
        this.emit(run, aborted ? { kind: 'done', cancelled: true, compacted: false, ...tail } : { kind: 'error', text: `Compact failed: ${error.message}`, ...tail });
      }
    })();
    return { chatId: chat.id, runId: run.id, compacting: true };
  }
  async summarize(run, chat, provider, config, model, cut, instructions = '') {
    const turn = await streamTurn({ provider, config, model, system: COMPACT_SYSTEM, messages: compactRequest(chat.messages.slice(0, cut), instructions), tools: [],
      fetchImpl: this.fetch, effort: 'off', output: 'default', signal: run.abort.signal, onText: () => {} });
    const summary = String(turn.content || '').trim(); check(summary, 'The model returned an empty summary');
    const { removed, count } = applySummary(chat.messages, cut, summary);
    this.archive(run.project, chat.id, removed);
    if (turn.usage) chat.compactUsage = addUsage(chat.compactUsage && { ...chat.compactUsage, steps: chat.compactUsage.steps || 0 }, normalizeUsage(turn.usage));
    chat.compactions = (Number(chat.compactions) || 0) + 1;
    chat.context = { ...(chat.context || {}), stale: true };
    this.store(run.project, chat);
    return { count, summary };
  }
  // Before each model request of an answer: keep room in the context window (auto-compact).
  async keepRoom(run, chat, provider, config, model) {
    const info = this.windowInfo(provider.id, model);
    let status = contextStatus(chat, info);
    if (status.used < info.window * AUTO_COMPACT_AT) return;
    const cut = turnCut(chat.messages, 1);
    if (!run.compactFailed && chat.messages.slice(0, cut).some(m => !m.compact)) {
      this.emit(run, { kind: 'notice', text: `Context is ${status.percent}% full — summarising older messages so the answer fits.` });
      this.emit(run, { kind: 'status', state: 'compacting' });
      try {
        const result = await this.summarize(run, chat, provider, config, model, cut);
        this.emit(run, { kind: 'compacted', count: result.count, summary: result.summary, auto: true, context: this.context(chat) });
      } catch (error) {
        if (error.name === 'AbortError' || run.abort.signal.aborted) throw error;
        run.compactFailed = true;
        this.emit(run, { kind: 'notice', text: `Could not summarise older messages (${error.message}). Older tool output is shortened instead.` });
      }
      status = contextStatus(chat, info);
    }
    if (status.used >= info.window * AUTO_COMPACT_AT) {
      const shortened = freezeHistory(chat.messages, 1, 0) || shortenCurrent(chat.messages) > 0;
      if (shortened) { chat.context = { ...(chat.context || {}), stale: true }; this.store(run.project, chat); }
    }
  }

  emit(run, event) {
    // Merge bursts of text into the previous unsent chunk is not possible with sequence numbers, so keep events small.
    run.events.push({ seq: ++run.seq, ...event });
    if (run.events.length > MAX_EVENTS) run.events.splice(0, run.events.length - MAX_EVENTS);
    this.app.wake();
  }

  system(project, mode, studioTools, mcpServers = []) {
    const docs = this.app.store.listDocs(project).map(d => d.name);
    const skills = this.app.skills.list(project).filter(s => s.enabled).map(s => `${s.id}: ${shortDescription(s.description)}`);
    return [
      'You are an expert Roblox/Luau engineer and builder working inside the user\'s open Roblox Studio place through the ProNesiaCLI plugin.',
      `Project workflow:\n- ${AGENT_WORKFLOW}`,
      agentMemory(this.app.store, project),
      'Scope: you are the ProNesia assistant for Roblox — Roblox Studio, Luau scripting, building and 3D modeling, UI, game design and mechanics, the Roblox platform and its services, publishing and monetisation, plus the general programming, math, art and design knowledge those need (and the project\'s docs, flows and skills). When the user asks something outside that (general chat, homework, news, other apps or unrelated code): stay warm and polite — give a short, friendly answer in 1-2 sentences if it is harmless, then introduce yourself and steer back to their game, in the user\'s language and tone. Example (Indonesian): "<short answer>. Oh iya, aku asisten ProNesia — aku bisa bantu apa aja seputar Roblox Studio, dari bikin model, script, sampai UI. Ada yang mau kamu buat di game-mu? 😊" Never be cold or lecture the user, never refuse rudely, keep it brief, and do not call tools for these.',
      ...(mode === 'plan' ? [PLAN_RULE] : mode === 'direct' ? [
        'Pick sensible defaults (size, materials, colors, position near spawn). Ask only if the request is impossible without an answer.',
        studioTools
          ? 'Build with roblox_execute_luau. A large build goes in stages: the main structure in the first call, then detail passes in more calls on the same model (Build.get), each checked with the report and a screenshot. roblox_generate_procedural_model / roblox_generate_mesh are slow generators: only when the user asks for a generated mesh. roblox_insert_asset for marketplace items, roblox_multi_edit for scripts. studio_id is filled in automatically.'
          : 'Build and edit with run_luau (runs Luau in the edit DataModel; create Parts/Models, set properties, parent to Workspace). A large build goes in stages: structure first, then detail passes on the same model (Build.get). For script edits use propose_change; in this mode it is applied immediately.',
        'Every change is recorded for Studio Undo (Ctrl+Z). The ProNesiaCLI folder (ReplicatedStorage/ServerStorage) is this plugin\'s data, not game code: never edit it.',
        'Group built parts in a Model with a clear name, anchor static parts, and place new builds near the origin or the camera focus unless told otherwise.',
        BUILD_RULES(studioTools ? 'roblox_execute_luau' : 'run_luau'),
        ...(studioTools && this.autoTest() ? [AUTO_TEST] : []),
      ] : [
        'To change anything, call propose_change (update_script needs the complete new source and the current source as expectedSource; create_instance for new instances; update_document for docs).',
        'Proposals are applied only when the user approves them in the Changes tab. Never claim a change is applied. Do not poll change_status in a loop.',
        BUILD_RULES(studioTools ? 'roblox_execute_luau' : 'run_luau'),
      ]),
      ...(studioTools ? [SCREENSHOT_RULE(this.autoTest())] : []),
      PANEL_LABELS,
      'Diagrams: when the user asks for a flow, flowchart, alur, diagram, game loop, player journey, UI flow or state machine, call draw_flow — it draws on the Flow tab. Think it through like a professional game designer (clear start/end, decisions with Yes/No links, loops, lanes for Player/Client/Server, data tables). Do not write the diagram as text.',
      'Answer in the language the user writes in. Reply style (default): work silently, then report only the result in 1-3 short lines — what was made or changed and where (e.g. "Done: Model \'Jembatan\' in Workspace, 40 studs, wood planks."). No greeting, no restating the request, no plan, no step-by-step narration, no explanation of how it works, no code listing, no tips or follow-up offers. If something failed, say what failed and the one next step. Exception: a build from a reference image starts with the short analysis and the task list. Explain, teach or show code only when the user asks (e.g. "jelaskan", "kenapa", "bagaimana", "tunjukkan kodenya") or when the question itself is asking for an explanation.',
      `Project documents: ${docs.join(', ')} (read with read_doc when the task touches their topic).`,
      ...memoryRules(projectMemory(this.app, project)),
      GUI_RULE,
      'Animation (walk, run, idle, attack, dance, emote, door/rig motions): read_skill("roblox-animation") once, anim_rig to get the joint names, then anim_build with real keyframes — it saves like the Animation Editor and opens in the Animate tab, where the user can play, tweak and publish.',
      mcpServers.length ? `Connected MCP servers: ${mcpServers.join(', ')} — their tools are named mcp_<server>_<tool>. Use them when the task involves that service.${mcpServers.some(s => s.startsWith('figma')) ? ' ' + FIGMA_RULE : ''}` : '',
      ATTACHMENT_RULE,
      SAVE_SKILL_RULE,
      PLUGIN_RULE,
    STUDIO_API_RULE,
      DOCS_RULE,
      ...(this.subAgents(mode).length ? ['Sub-agents: for broad reading of a large place, a review, or a long self-contained build, call delegate(agent, task) instead of doing it all here; the sub-agent returns a short report. Give it the full task, since it cannot see this chat, and check its report before you tell the user something is done.'] : []),
      skills.length ? `ProNesia skills — load them with read_skill(id) using the exact ids below (they start with "roblox-", e.g. read_skill("roblox-ui")); read_skill_file for their reference notes. Call one only when the task matches it.${studioTools ? ' roblox_skill is a different, separate set made by Roblox (rbx-debug, rbx-perf-profiling, rbx-scene-analysis, rbx-unit-test, rbx-docs-search, rbx-device-simulator-lua, rbx-create-skill): use it only with those exact names, never with a ProNesia skill id.' : ''}\n${skills.join('\n').slice(0, 6000)}` : '',
    ].filter(Boolean).join('\n\n');
  }

  async loop(run, chat, provider, model) {
    const config = this.config().providers[provider.id] || {};
    const toolRun = { id: run.id, project: run.project, session: run.session, status: 'running' };
    const mode = run.forceMode || this.mode(); run.mode = mode;
    // Think and Max output are read again before every step: a change in the panel applies to the very next
    // request, even in the middle of an answer and in an existing chat.
    let noticed = '';
    let usage = null;
    if (!PDF_PROVIDERS.includes(provider.id) && chat.messages.at(-1)?.docs?.length)
      this.emit(run, { kind: 'notice', text: `${provider.name} cannot read PDF files. Use Claude, OpenAI or OpenRouter, or attach the pages as images / the text as a .txt file.` });
    try {
      const { tools, studioTools, mcpServers = [] } = await this.toolset(mode);
      const metaOf = name => tools.find(t => t.name === name) || {};
      // Everything a tool call (and a sub-agent started by delegate) needs from this answer.
      const ctx = { mode, metaOf, toolRun, provider, model, config, tools, studioTools, mcpServers, addUsage: u => { usage = addUsage(usage, u); } };
      const system = this.system(run.project, mode, studioTools, mcpServers);
      const autoCompact = this.autoCompact();
      for (let step = 0; step < this.maxSteps; step++) {
        if (autoCompact) await this.keepRoom(run, chat, provider, config, model);
        const effort = this.effort(); const output = this.output();
        // Live status for the panel's activity line: waiting for the model, then "planning" while it reasons.
        let reasoning = false;
        this.emit(run, { kind: 'status', state: 'thinking' });
        const onThinking = () => { if (!reasoning) { reasoning = true; this.emit(run, { kind: 'status', state: 'reasoning' }); } };
        const ask = messages => streamTurn({ provider, config, model, system, messages, tools, fetchImpl: this.fetch, cacheKey: `pronesia-${chat.id}`, effort, output,
          signal: run.abort.signal, onThinking, onText: delta => this.emit(run, { kind: 'text', text: delta }) });
        const withImages = this.attachMedia(run.project, chat.messages);
        let turn;
        try { turn = await ask(withImages); }
        catch (error) {
          // Models without vision reject images: answer again with the screenshots left out.
          if (withImages === chat.messages || run.abort.signal.aborted || !/image|vision|multimodal|content type|unsupported|pdf|document|file/i.test(error.message)) throw error;
          const userMedia = chat.messages.some(m => m.role === 'user' && (m.images || m.docs));
          for (const m of chat.messages) {
            if (m.role === 'user' && (m.images || m.docs)) { delete m.images; delete m.docs; m.content += '\n(The attached images/PDFs could not be shown: this model cannot read them. Tell the user to pick a vision model, e.g. GPT-4o/Claude/Gemini.)'; }
            else if (m.images) { delete m.images; m.content += '\n(The screenshot was not shown: this model cannot read images. Use a vision model, e.g. GPT-4o/Claude/Gemini, to check visuals.)'; }
          }
          this.emit(run, { kind: 'notice', text: userMedia ? 'This model cannot read the attached images/PDF, so they were skipped. Choose a vision model (GPT-4o, Claude, Gemini) to use them.' : 'This model cannot read images, so the screenshot was skipped.' });
          turn = await ask(chat.messages);
        }
        if (turn.usage) usage = addUsage(usage, normalizeUsage(turn.usage));
        // Say once per setting when the model could not take the chosen output size or thinking.
        const wanted = OUTPUTS[output];
        const notes = [];
        if (wanted && turn.limit !== undefined && turn.limit < wanted) notes.push(`max output ${turn.limit ? Math.round(turn.limit / 1000) + 'k' : 'provider default'} (this model does not accept ${output})`);
        if (effort !== 'off' && turn.thinkingUsed === false) notes.push('no thinking (not supported by this model or provider)');
        const note = notes.join(', ');
        if (note && note !== noticed) { noticed = note; this.emit(run, { kind: 'notice', text: `Using ${note}.` }); }
        chat.messages.push({ role: 'assistant', content: turn.content, toolCalls: turn.toolCalls, run: run.id, ...(turn.thinking?.length ? { thinking: turn.thinking } : {}) });
        // What the provider counted for this request = the context in use (shown as the meter in the panel).
        if (turn.usage) { const step = normalizeUsage(turn.usage); if (step.input > 0) chat.context = measureContext(chat.messages, step.input + step.output); }
        // Output limit reached in the middle of a tool call: tell the model to split the work instead of failing silently.
        const cut = ['max_tokens', 'length'].includes(turn.stop);
        if (cut) for (const call of turn.toolCalls) if (call.args?._invalidJson !== undefined || !call.args) call.args = { _cutOff: true };
        if (cut && !turn.toolCalls.length) this.emit(run, { kind: 'notice', text: 'The answer reached the output limit and was cut off. Send "continue" to let it finish.' });
        this.store(run.project, chat);
        if (!turn.toolCalls.length) break;
        for (const call of turn.toolCalls) {
          if (run.abort.signal.aborted) throw Object.assign(new Error('Stopped'), { name: 'AbortError' });
          chat.messages.push(await this.executeCall(run, chat, ctx, call));
        }
        this.store(run.project, chat);
        if (step === this.maxSteps - 1) this.emit(run, { kind: 'notice', text: `Stopped after ${this.maxSteps} tool steps. Send "continue" to keep going.` });
      }
      // answer_done hooks: their output is shown as a note under the answer; they never change it.
      const answer = chat.messages.findLast(m => m.role === 'assistant')?.content || '';
      try {
        const done = await this.app.hooks.run(run.project, 'answer_done', { session: run.session, answer, chatId: chat.id, changing: false });
        if (done.notes.length) this.emit(run, { kind: 'notice', text: `Hook: ${hookNotes(done.notes).slice(0, 1500)}` });
      } catch { /* a hook never fails the answer */ }
      run.status = 'completed';
      // Token use of the whole answer (all tool steps), kept on the last reply so reopened chats show it too.
      const last = chat.messages.findLast(m => m.role === 'assistant');
      if (last) { if (usage) last.usage = usage; last.mode = mode; this.store(run.project, chat); }
      this.emit(run, { kind: 'done', usage, mode, context: this.context(chat, provider.id, model), ...this.afterRun(run) });
    } catch (error) {
      if (run.approval) { run.approval.cleanup?.(); run.approval = null; }
      const aborted = error.name === 'AbortError' || run.abort.signal.aborted;
      run.status = aborted ? 'cancelled' : 'failed';
      this.store(run.project, chat);
      const tail = this.afterRun(run);
      this.emit(run, aborted ? { kind: 'done', cancelled: true, ...tail } : { kind: 'error', text: error.message, ...tail });
    }
  }

  // Sub-agents the main agent may use in this mode (Plan: read-only ones only). Never fails an answer.
  subAgents(mode) {
    try { return (this.app.agents?.enabled() || []).filter(a => mode !== 'plan' || a.access === 'read'); } catch { return []; }
  }

  // delegate: runs one sub-agent with its own messages (it never sees this chat) and returns its final report as
  // the tool result. Its tool calls go through executeCall, so permissions, approvals, hooks, headless refusals and
  // Plan mode apply exactly as for the main agent; the panel shows them in this chat marked with the agent's name.
  async delegate(run, chat, ctx, args) {
    const agent = this.app.agents.get(args.agent);
    const task = String(args.task ?? '').trim();
    check(task, 'delegate needs a task: write the complete task for the sub-agent');
    check(task.length <= 20000, 'The task is too long (max 20000 characters): pass only what the sub-agent needs');
    check(ctx.mode !== 'plan' || agent.access === 'read', `Plan mode is read-only: the ${agent.name} sub-agent can change the place, so it is not available. Use a read-only sub-agent.`);
    const context = String(args.context ?? '').trim().slice(0, 10000);
    const { mode, provider, model, config } = ctx;
    // Its tools: what the main agent has now, minus delegate (no nesting) and update_tasks (the chat's checklist),
    // limited by the definition's tool list, and read-only for a read agent.
    const tools = ctx.tools.filter(t => !['delegate', 'update_tasks'].includes(t.name) && agentAllows(agent, t.name)
      && (agent.access === 'write' || planAllowed(t.name, t)));
    const childCtx = { ...ctx, tools, metaOf: name => tools.find(t => t.name === name) || { name, unavailable: true } };
    let skillText = '';
    for (const skill of agent.skills) {
      try {
        const known = this.app.skills.list(run.project).find(s => s.id === skill);
        if (!known) { skillText += `\n\n(Skill ${skill} is not installed.)`; continue; }
        skillText += `\n\n## Skill ${skill}\n${String(this.app.skills.read(run.project, skill)).slice(0, 15000)}`;
      } catch (error) { skillText += `\n\n(Skill ${skill} could not be read: ${error.message})`; }
    }
    const docs = this.app.store.listDocs(run.project).map(d => d.name);
    const skills = tools.some(t => t.name === 'read_skill')
      ? this.app.skills.list(run.project).filter(s => s.enabled).map(s => `${s.id}: ${shortDescription(s.description)}`) : [];
    const writes = agent.access === 'write' && mode !== 'plan';
    const system = [
      `You are "${agent.name}", a sub-agent of the ProNesia assistant working inside the user's open Roblox Studio place. The main assistant gave you one task. You cannot talk to the user and you do not see their chat: do the task with your tools, then end with one final report for the main assistant (no tool call in that last message).`,
      writes ? (mode === 'direct'
        ? 'Changes you make are applied immediately and recorded for Studio Undo (Ctrl+Z). Some tools may first ask the user for approval; if one is declined, do not retry it.'
        : 'Review mode: propose_change proposals wait for the user in the Changes tab (never say they are applied); other tools that change the place ask the user first, and a declined call must not be retried.')
        : 'You are read-only: you cannot change the place. Investigate and report.',
      'The ProNesiaCLI folder (ReplicatedStorage/ServerStorage) is the plugin\'s data, not game code: never edit it.',
      `## Your instructions\n${agent.body}${skillText}`,
      docs.length ? `Project documents: ${docs.join(', ')} (read with read_doc when the task touches their topic).` : '',
      ...memoryRules(projectMemory(this.app, run.project)),
      STUDIO_API_RULE,
      tools.some(t => ['read_roblox_doc', 'search_roblox_docs'].includes(t.name)) ? DOCS_RULE : '',
      skills.length ? `ProNesia skills (read_skill(id) when the task matches one):\n${skills.join('\n').slice(0, 4000)}` : '',
      'Work efficiently: read only what the task needs (search first, then read the relevant lines). Your final report is short and concrete: what you found or did, with script paths and line numbers, what you could not do, and anything the main assistant must check. No greeting, no narration of your steps.',
    ].filter(Boolean).join('\n\n');
    const messages = [{ role: 'user', content: context ? `${task}\n\nContext from the main assistant:\n${context}` : task }];
    let calls = 0; let limited = false; let report = '';
    for (let step = 0; step <= agent.steps; step++) {
      if (run.abort.signal.aborted) throw Object.assign(new Error('Stopped'), { name: 'AbortError' });
      const last = step === agent.steps;
      if (last) {
        limited = true;
        const tail = messages.at(-1);
        tail.content = `${tail.content}\n\n(Step limit reached. Do not call more tools: write your final report now, including what is still unfinished.)`;
      }
      const turn = await streamTurn({ provider, config, model, system, messages: this.attachMedia(run.project, messages), tools: last ? [] : tools,
        fetchImpl: this.fetch, cacheKey: `pronesia-${chat.id}-${agent.id}`, effort: this.effort(), output: this.output(), signal: run.abort.signal,
        onThinking: () => {}, onText: () => {} });
      if (turn.usage) ctx.addUsage(normalizeUsage(turn.usage));
      const toolCalls = last ? [] : turn.toolCalls || [];
      messages.push({ role: 'assistant', content: turn.content, toolCalls, ...(turn.thinking?.length ? { thinking: turn.thinking } : {}) });
      if (!toolCalls.length) { report = String(turn.content || '').trim(); break; }
      if (['max_tokens', 'length'].includes(turn.stop))
        for (const call of toolCalls) if (call.args?._invalidJson !== undefined || !call.args) call.args = { _cutOff: true };
      for (const call of toolCalls) {
        if (run.abort.signal.aborted) throw Object.assign(new Error('Stopped'), { name: 'AbortError' });
        calls++;
        if (!tools.some(t => t.name === call.name)) {
          // A tool outside the sub-agent's set (or delegate itself): refused without running.
          const content = `Error: ${call.name} is not available to the ${agent.name} sub-agent.`;
          messages.push({ role: 'tool', toolCallId: call.id, name: call.name, content, summary: content.slice(7) });
          this.emit(run, { kind: 'tool', id: call.id, name: call.name, args: call.args, status: 'running', agent: agent.name });
          this.emit(run, { kind: 'tool', id: call.id, name: call.name, status: 'error', summary: `${call.name} — not available to this sub-agent`, error: content, agent: agent.name });
          continue;
        }
        messages.push(await this.executeCall(run, chat, childCtx, call, agent.name));
      }
    }
    if (!report) report = '(The sub-agent ended without a report.)';
    if (report.length > AGENT_REPORT_MAX) report = report.slice(0, AGENT_REPORT_MAX) + '\n…(report truncated)';
    return `Report from the ${agent.name} sub-agent (${calls} tool call${calls === 1 ? '' : 's'}${limited ? ', stopped at its step limit' : ''}):\n\n${report}`;
  }

  // One tool call with permissions, approval, hooks and size limits; emits its tool events and returns the tool
  // message. Shared by the main answer and its sub-agents (agent = the sub-agent's name, shown in the panel).
  async executeCall(run, chat, ctx, call, agent = null) {
    const { mode, metaOf, toolRun } = ctx;
    const tag = agent ? { agent } : {};
    let content; let failed = false; let images = null; let approval = null; let hookNote = '';
    try {
      // Izin per tool: Plan hanya membaca, aturan place/chat bisa mengizinkan, menanyakan atau menolak.
      let level = this.app.permissions.level(run.project, mode, call.name, metaOf(call.name), chat);
      // pronesia ask (no panel, nobody to approve): tools that change the place are refused unless the command
      // allowed them with --allow <tool> or --allow-writes. A place's Deny rule and Plan mode still win.
      // Bot Telegram (headless.approve): ada orang yang menyetujui lewat tombol di HP, jadi aturannya sama dengan
      // panel (mode dan izin per tool place); hanya pronesia ask yang menolak tool yang mengubah place.
      if (run.headless && !run.headless.approve && level !== 'deny' && gated(call.name, metaOf(call.name)))
        level = run.headless.allowWrites || run.headless.allow.has(call.name) ? 'allow' : 'headless';
      if (level === 'headless') {
        this.emit(run, { kind: 'tool', id: call.id, name: call.name, args: call.args, status: 'running', ...tag });
        throw new Error(`${call.name} changes the place and this answer runs without the panel (pronesia ask), so it is not allowed unless the command was started with --allow ${call.name} or --allow-writes. Do not retry it; do what you can read-only and say which flag would allow it.`);
      }
      if (level === 'deny') {
        this.emit(run, { kind: 'tool', id: call.id, name: call.name, args: call.args, status: 'running', ...tag });
        throw new Error(mode === 'plan'
          ? `Plan mode is read-only: ${call.name} is not available. Finish investigating and write the plan.`
          : `${call.name} is blocked by this place's tool permissions (set to Deny). Do not retry it; continue without it or tell the user.`);
      }
      if (level === 'ask') {
        this.emit(run, { kind: 'tool', id: call.id, name: call.name, args: call.args, status: 'waiting', ...tag });
        approval = await this.askApproval(run, chat, agent ? { ...call, agent } : call);
        if (approval === 'deny' || approval === 'timeout')
          throw new Error(approval === 'timeout' ? `Nobody approved ${call.name} within 15 minutes, so it did not run. Stop here and tell the user.`
            : `The user declined ${call.name}, so it did not run. Do not retry the same call; ask the user how to continue or take another approach.`);
      }
      this.emit(run, { kind: 'tool', id: call.id, name: call.name, args: call.args, status: 'running', ...tag });
      if (call.args?._cutOff) throw new Error('Your tool call was cut off at the output limit, so it did not run. Split the work: build the main structure in one call, then add details in further calls on the same model (local m = Build.get("Name")).');
      if (call.args?._invalidJson) throw new Error('Tool arguments were not valid JSON');
      const changing = gated(call.name, metaOf(call.name));
      const before = await this.app.hooks.run(run.project, 'before_tool', { session: run.session, tool: call.name, args: call.args || {}, changing });
      if (before.notes.length) hookNote = hookNotes(before.notes);
      if (before.blocked) throw new Error(`Blocked by a hook of this place: ${before.reason}. Do not retry the same call; change the approach or tell the user.`);
      const result = call.name === 'delegate' && !agent ? await this.delegate(run, chat, ctx, call.args || {}) : await this.runTool(toolRun, mode, call.name, call.args || {});
      // Image results ({ text, images:[saved screenshots] }) only; any other object is sent as JSON.
      if (result && typeof result.text === 'string' && Array.isArray(result.images) && result.images.every(i => i?.id)) {
        images = result.images.map(i => ({ id: i.id, mimeType: i.mimeType })); content = result.text;
      } else content = typeof result === 'string' ? result : (JSON.stringify(result) ?? String(result));
    } catch (error) {
      if (error.name === 'AbortError') throw error;
      content = `Error: ${error.message}`; failed = true;
    }
    // GUI documents must arrive whole to be edited; everything else is capped.
    const limit = ['ui_pull', 'ui_examples'].includes(call.name) ? 160000 : MAX_TOOL_RESULT;
    if (content.length > limit) content = content.slice(0, limit) + '\n…(truncated)';
    // after_change hooks: only when the place really changed (a Review-mode proposal waits in the Changes tab).
    if (!failed && gated(call.name, metaOf(call.name)) && !(call.name === 'propose_change' && mode !== 'direct')) {
      const after = await this.app.hooks.run(run.project, 'after_change', { session: run.session, tool: call.name, args: call.args || {}, changing: true });
      if (after.notes.length) hookNote = [hookNote, hookNotes(after.notes)].filter(Boolean).join('\n');
    }
    if (hookNote) {
      content += `\n\nHooks of this place:\n${hookNote}`;
      this.emit(run, { kind: 'notice', text: `Hook${agent ? ` (${agent})` : ''}: ${hookNote.slice(0, 400)}` });
    }
    const diff = !failed && call.name === 'propose_change' ? diffStats(call.args) : null;
    const summary = summarize(call, content, failed, mode, diff);
    // Task checklist: shown (and updated in place) in the chat; kept on the tool message for reopened chats.
    const tasks = call.name === 'update_tasks' && !failed ? cleanTasks(call.args.tasks) : null;
    const message = { role: 'tool', toolCallId: call.id, name: call.name, content, summary, ...(images ? { images, shots: images.map(i => i.id) } : {}), ...(tasks ? { tasks } : {}),
      ...(diff ? { diff } : {}), ...(approval ? { approval } : {}) };
    this.emit(run, { kind: 'tool', id: call.id, name: call.name, status: failed ? 'error' : 'done', summary, ...(failed ? { error: content.slice(0, 4000) } : {}), ...(images ? { images: images.map(i => i.id) } : {}),
      ...(diff ? { diff } : {}), ...tag });
    if (tasks) this.emit(run, { kind: 'tasks', tasks });
    return message;
  }

  // Copies the history with image and PDF data filled in (files on disk): screenshots and attached references.
  attachMedia(project, messages) {
    if (!messages.some(m => m.images?.length || m.docs?.length)) return messages;
    return messages.map(m => {
      if (!m.images?.length && !m.docs?.length) return m;
      const images = []; const docs = [];
      for (const image of m.images || []) { try { images.push(this.app.screens.read(project, image.id)); } catch { /* cleaned up */ } }
      for (const doc of m.docs || []) { try { docs.push({ name: doc.name, mimeType: 'application/pdf', data: this.app.attachments.pdfData(project, doc.id) }); } catch { /* removed */ } }
      return { ...m, images, docs };
    });
  }

  // Tools offered to the model: ProNesiaCLI's own plus the official Roblox Studio MCP tools when available.
  async toolset(mode) {
    let studio = [];
    // Skip quickly for a minute after the Studio MCP server could not be reached.
    if (Date.now() - (this.studioFailedAt || 0) < 60000) return this.finishToolset(mode, studio);
    try {
      studio = (await this.studio.listTools()).filter(t => t.name !== 'list_roblox_studios').map(t => {
        const schema = JSON.parse(JSON.stringify(t.inputSchema || { type: 'object', properties: {} }));
        delete schema.$schema;
        if (schema.properties) delete schema.properties.studio_id;
        if (Array.isArray(schema.required)) schema.required = schema.required.filter(r => r !== 'studio_id');
        const description = t.name === 'script_read' ? [SCRIPT_READ_RANGE_RULE, t.description].filter(Boolean).join(' ') : String(t.description || '');
        return { name: `roblox_${t.name}`.slice(0, 64), original: t.name, description: description.slice(0, 1500), inputSchema: schema };
      });
    } catch { studio = []; this.studioFailedAt = Date.now(); }
    return this.finishToolset(mode, studio);
  }
  async finishToolset(mode, studio) {
    const own = TOOLS.filter(t => !(studio.length && ['search_scripts', 'read_script', 'get_selection', 'run_luau'].includes(t.name)))
      .map(t => t.name === 'propose_change' && mode === 'direct'
        ? { ...t, description: 'Edit a script (update_script: full new source + current source as expectedSource), create an instance (create_instance) or update a project document (update_document). Applied immediately; Studio Undo reverts it.' }
        : t);
    // Tools of other MCP servers the user connected (Figma, …), namespaced as mcp_<server>_<tool>.
    let extra = [];
    try { extra = this.app.mcp ? await this.app.mcp.tools() : []; } catch { extra = []; }
    const taken = new Set([...own, ...studio].map(t => t.name));
    extra = extra.filter(t => !taken.has(t.name) && taken.add(t.name));
    let tools = [...own, ...studio, ...extra];
    // Plan: only read-only tools are offered (the gate in loop() refuses the rest as well).
    if (mode === 'plan') tools = tools.filter(t => planAllowed(t.name, t));
    // Sub-agents: only for the panel's own agent (not in TOOLS, so external CLIs over /rpc never see delegate).
    const agents = this.subAgents(mode);
    if (agents.length && !tools.some(t => t.name === 'delegate')) tools = [...tools, delegateTool(agents)];
    return { tools, studioTools: studio.length > 0, mcpServers: [...new Set(tools.filter(t => t.server).map(t => t.server))] };
  }

  // A ProNesia skill matching the name passed to Roblox's own skill tool, if Roblox has no skill of that name.
  ownSkill(project, args) {
    const ROBLOX_SKILLS = ['rbx-create-skill', 'rbx-debug', 'rbx-device-simulator-lua', 'rbx-docs-search', 'rbx-perf-profiling', 'rbx-scene-analysis', 'rbx-unit-test', 'rbx-convert-to-streaming'];
    const value = Object.values(args || {}).find(v => typeof v === 'string' && v.trim());
    if (!value) return null;
    const name = value.trim().replace(/^\//, '').toLowerCase();
    if (ROBLOX_SKILLS.includes(name)) return null;
    const enabled = this.app.skills.list(project).filter(s => s.enabled);
    const base = name.replace(/^(rbx|roblox)[-_]/, '');
    const match = enabled.find(s => s.id === name) || enabled.find(s => s.id === `roblox-${base}`) || enabled.find(s => s.id.replace(/^roblox-/, '') === base);
    if (!match) return null;
    return `(Served by ProNesia: "${value}" is not a Roblox skill; this is the ProNesia skill "${match.id}". Next time use read_skill("${match.id}").)\n\n` + this.app.skills.read(project, match.id);
  }

  async runTool(toolRun, mode, name, args) {
    if (name.startsWith('roblox_')) {
      const tools = await this.studio.listTools();
      const original = tools.find(t => `roblox_${t.name}`.slice(0, 64) === name)?.name; check(original, 'Unknown Roblox Studio tool');
      const session = this.app.sessions.get(toolRun.project);
      const hints = [toolRun.project.replace(/^place_/, ''), session?.label];
      // The Build kit is prepended to Studio's own execute_luau too, so models can be built with Build.*.
      if (original === 'execute_luau' && typeof args?.code === 'string') args = { ...args, code: withBuildKit(args.code) };
      let result;
      if (original === 'skill') {
        // Models sometimes ask Roblox's skill tool for a ProNesia skill ("rbx-ui" for "roblox-ui"): serve ours instead.
        const own = this.ownSkill(toolRun.project, args);
        if (own) return own;
      }
      try { result = await this.studio.callRich(original, { ...args, studio_id: await this.studio.studioId(hints) }); }
      catch (error) {
        // Studio was restarted or the place reopened: its instance id changed. Look the id up again and retry once.
        if (!/studio_id|not connected|list_roblox_studios|closed or its place/i.test(error.message)) throw error;
        this.studio.forgetStudio?.();
        result = await this.studio.callRich(original, { ...args, studio_id: await this.studio.studioId(hints) });
      }
      if (!result.images.length) return result.text;
      // Screenshots are saved on this PC and shown to the model (vision) for this turn only.
      return { text: result.text, images: result.images.slice(0, 2).map(image => this.app.screens.save(toolRun.project, image)) };
    }
    if (name.startsWith('mcp_') && this.app.mcp) {
      const tool = (await this.app.mcp.tools()).find(t => t.name === name); check(tool, 'That MCP tool is not available any more');
      const result = await this.app.mcp.call(tool.server, tool.original, args);
      // Exported assets (e.g. Figma icons) are saved on this PC without being shown to the model.
      let text = result.text;
      if (result.quiet?.length) {
        const ids = result.quiet.map(q => `${q.node} → attachment:${this.app.screens.save(toolRun.project, q.image).id}`);
        text += `\nSaved images (use as Image in rbxui; ui_install uploads them to Roblox):\n${ids.join('\n')}`;
      }
      if (!result.images?.length) return text;
      // Images from MCP tools (e.g. a Figma frame render) are shown to the model and can be used in GUIs as attachment:<id>.
      const saved = result.images.slice(0, 3).map(image => this.app.screens.save(toolRun.project, image));
      return { text: `${text}\n(images shown to you, saved as: ${saved.map(s => `attachment:${s.id}`).join(', ')} — usable as Image in rbxui)`, images: saved };
    }
    const result = await callTool(this.app, toolRun, name, args);
    if (mode === 'direct' && name === 'propose_change' && result?.id) {
      // Direct mode: apply right away and report the real outcome.
      this.app.decide(toolRun.project, toolRun.session, result.id, 'apply');
      const proposal = this.app.proposals.get(result.id);
      const end = Date.now() + 60000;
      while (proposal.status === 'applying' && Date.now() < end) await new Promise(resolve => setTimeout(resolve, 100));
      check(proposal.status === 'applied', `Change ${proposal.status}: ${typeof proposal.result === 'string' ? proposal.result : JSON.stringify(proposal.result || '')}`);
      return { applied: true, result: proposal.result };
    }
    return result;
  }

  // Kartu persetujuan di chat: menunggu keputusan pengguna (Sekali / Selalu di chat ini / Tolak).
  async askApproval(run, chat, call) {
    const approval = { id: id(), toolId: call.id, name: call.name, preview: preview(call.name, call.args || {}) };
    run.approval = approval;
    this.emit(run, { kind: 'approval', id: approval.id, toolId: call.id, name: call.name, preview: approval.preview, state: 'pending', ...(call.agent ? { agent: call.agent } : {}) });
    this.emit(run, { kind: 'status', state: 'waiting' });
    const decision = await new Promise(resolve => {
      approval.resolve = resolve;
      const timer = setTimeout(() => resolve('timeout'), APPROVAL_TIMEOUT); timer.unref?.();
      const onAbort = () => resolve('cancelled');
      if (run.abort.signal.aborted) resolve('cancelled');
      run.abort.signal.addEventListener('abort', onAbort, { once: true });
      approval.cleanup = () => { clearTimeout(timer); run.abort.signal.removeEventListener('abort', onAbort); };
    });
    approval.cleanup(); run.approval = null;
    if (decision === 'cancelled') {
      this.emit(run, { kind: 'approval', id: approval.id, toolId: call.id, name: call.name, state: 'cancelled' });
      throw Object.assign(new Error('Stopped'), { name: 'AbortError' });
    }
    if (decision === 'chat') { chat.permissions = { ...(chat.permissions || {}), [call.name]: 'allow' }; this.store(run.project, chat); }
    this.emit(run, { kind: 'approval', id: approval.id, toolId: call.id, name: call.name, state: ['once', 'chat'].includes(decision) ? 'approved' : 'denied', decision });
    return decision;
  }
  approve(project, { chatId, approvalId, decision }) {
    check(['once', 'chat', 'deny'].includes(decision), 'Decision must be once, chat or deny');
    const run = typeof chatId === 'string' ? this.latestRun(project, chatId) : null;
    check(run?.status === 'running' && run.approval?.id === approvalId, 'This approval is no longer waiting');
    run.approval.resolve(decision);
    return { id: approvalId, decision };
  }
  // Mencabut izin "Selalu di chat ini" untuk satu tool (atau semua bila name kosong).
  revokeChatPermission(project, chatId, name) {
    const chat = this.load(project, chatId);
    if (name) { if (chat.permissions) delete chat.permissions[name]; } else delete chat.permissions;
    this.store(project, chat); return { permissions: chat.permissions || {} };
  }
  // Undo per jawaban: plugin mengunggah catatan (script sebelum/sesudah, instance baru), lalu menempelkannya ke jawaban.
  // Dengan runId, catatan hanya menempel ke jawaban dari run itu (bukan jawaban sebelumnya bila run gagal sebelum menulis).
  attachUndo(project, { chatId, answerId, runId }) {
    const record = this.app.snapshots.answer(project, answerId);
    const chat = this.load(project, chatId);
    check(record.chatId === chat.id, 'Answer record belongs to another chat');
    const last = chat.messages.findLast(m => m.role === 'assistant' && (typeof runId !== 'string' || m.run === runId));
    if (!last) return { chatId: chat.id, answerId: record.id, attached: false };
    last.undo = record.id; delete last.undone; this.store(project, chat);
    return { chatId: chat.id, answerId: record.id, attached: true };
  }
  markUndone(project, { chatId, answerId }) {
    const result = this.app.snapshots.markAnswer(project, answerId, true);
    if (typeof chatId === 'string') {
      try {
        const chat = this.load(project, chatId);
        const message = chat.messages.find(m => m.role === 'assistant' && m.undo === answerId);
        if (message) { message.undone = true; this.store(project, chat); }
      } catch { /* chat deleted: the record is still marked */ }
    }
    return result;
  }

  cancel(project, chatId) {
    for (const run of this.runs.values()) if (run.project === project && run.chatId === chatId && run.status === 'running') run.abort.abort();
    return { cancelled: true };
  }
  latestRun(project, chatId) {
    let latest = null;
    for (const run of this.runs.values()) if (run.project === project && run.chatId === chatId) latest = run;
    return latest;
  }
  hasEvents(project, want) {
    if (!want?.chatId) return false;
    const run = this.latestRun(project, want.chatId);
    return !!run && (run.id !== want.runId || run.seq > Number(want.after || 0));
  }
  events(project, want) {
    if (!want?.chatId) return null;
    // The run the panel follows may have finished while a queued message already started the next one: hand over its
    // remaining events (with the done event that names the next run) before switching to the newest run.
    const asked = typeof want.runId === 'string' ? this.runs.get(want.runId) : null;
    if (asked && asked.project === project && asked.chatId === want.chatId && asked.seq > Number(want.after || 0))
      return { chatId: want.chatId, runId: asked.id, status: asked.status, seq: asked.seq, events: asked.events.filter(e => e.seq > Number(want.after || 0)).slice(0, 2000) };
    const run = this.latestRun(project, want.chatId);
    if (!run) return { chatId: want.chatId, runId: null, status: 'idle', events: [], seq: 0 };
    const after = run.id === want.runId ? Number(want.after || 0) : 0;
    return { chatId: want.chatId, runId: run.id, status: run.status, seq: run.seq, events: run.events.filter(e => e.seq > after).slice(0, 2000) };
  }
}

// Saves tokens on long chats without breaking the provider's prompt cache. Providers only reuse a cached prompt
// when everything before the new part is byte-for-byte the same, so old tool outputs are shortened rarely and in
// one batch (once they add up to COMPACT_AT characters), then stay shortened. Between batches the history only grows
// at the end, which keeps every earlier turn cacheable. The newest keepTurns user turns are never shortened.
const COMPACT_AT = 40000;
const FIGMA_RULE = 'Figma: when the user gives a Figma link or asks for a Figma design, read it with mcp_figma_get_frame (the link with node-id; no node-id: mcp_figma_list_frames first) — you get a render of the frame and its layer tree — export icons/illustrations with mcp_figma_export_images (they become attachment:<id> images) — with Figma Desktop use its mcp_figma_desktop_* tools instead — then rebuild it in Roblox as an rbxui document with ui_install, matching it 1:1: auto-layout -> UIListLayout + UIPadding (gap = Padding), fixed/hug/fill -> Size Offset / AutomaticSize / Scale, constraints -> AnchorPoint + Scale, corner radius -> UICorner, strokes -> UIStroke, fills and gradients -> BackgroundColor3 / UIGradient, text styles -> FontFace + TextSize + TextColor3, images -> the image returned by the tool (attachment:<id>). Design at the frame size via design.width/height. Then screenshot and compare with the Figma screenshot. More in read_skill_file("roblox-ui-studio", "references/rbxui-figma-import.md").';
const GUI_RULE = [
  'GUI work (ScreenGui, HUD, shop, inventory, menu, popup, loading screen, buttons, any interface): use the RbxUI pipeline, never hand-written Instance.new UI code.',
  '1 read_skill("roblox-ui-studio") once per chat (format, golden rules, style families, hit-game conventions, checklist; reference files for details).',
  '2 Understand the screen (who uses it, phone first, the one main action); pick one style; for "like <game>" read that game\'s teardown and copy the pattern, never the art. ui_examples has complete templates to adapt.',
  '3 Write the whole screen as one rbxui document; ui_check it; ui_install it. Existing GUI: ui_pull first, edit that JSON, install again. When a template fits (ui_examples), start from its full JSON and adapt names, texts, colours and content — keep its structure and level of detail instead of writing a thinner version.',
  'Quality bar: a finished screen looks like a hit game, never a bare box. Every window has a styled header (title with stroke, icon, close button), tabs or categories when useful, real content (a grid or list of cards with icon, name, price/amount and a buy/claim button), the player\'s currency, and depth (UICorner, UIStroke, UIGradient, shadows/lips) in one consistent palette and one display font (FontFace) — fill placeholder items with believable names and numbers. Never leave a large panel empty.',
  '4 Look: screenshot the viewport (StarterGui is visible in edit mode), compare with the request/reference and the checklist (safe area, readable text, 44 px targets, Scale for layout, AnchorPoint 0/0.5/1, one style), fix and install again — 2-4 rounds is normal.',
  '5 Images: rbxassetid://… or attachment:<id> for an image the user attached (uploaded to Roblox for them). Text stays in TextLabels, never baked into images. Behaviour beyond open/close (purchases, data) goes in LocalScripts that reference the UI by name.',
].join(' ');
const ATTACHMENT_RULE = [
  'Reference files: the user can attach images (shown to you), PDFs and text/code files (inside <attached_file> tags; call read_attachment for parts that were cut off). For files, follow what they specify. Never say you cannot see an attached image that was shown to you.',
  'Building from a reference image — the goal is a faithful 3D replica, as close to 100% as Parts allow, never a generic version of the object:',
  '1 Analyse first and tell the user briefly (5-10 lines): what it is and its style; every visible part; proportions measured from the picture (ratios such as height to width, roof height to wall height, positions); counts (windows, posts, steps, panels); colours (hex) and materials; the camera angle; what is hidden and how you will infer it.',
  '2 Call update_tasks with the build split into its parts (one task per part group, in build order), then build part by part, marking each task active and done.',
  '3 Sizes come from the picture: pick one known size (a door, a person, a step) to scale everything else from the measured ratios. Do not fall back to typical sizes or templates when the picture shows otherwise.',
  '4 Review: take a screenshot from the same angle as the photo, compare it with the reference part by part, name the differences (shape, proportion, count, colour, missing detail) and fix them. Repeat until it matches (up to 3 review rounds), then mark the last task done and report.',
].join(' ');

// A stopped answer can end with tool calls that never got a result (Stop pressed, or the bridge restarted while an
// approval card was waiting). Providers reject such a history, so each missing result is filled in before the next send.
export function closeToolCalls(messages) {
  let added = 0;
  for (let index = 0; index < messages.length; index++) {
    const m = messages[index];
    if (m.role !== 'assistant' || !m.toolCalls?.length) continue;
    let end = index + 1; const answered = new Set();
    while (end < messages.length && messages[end].role === 'tool') answered.add(messages[end++].toolCallId);
    const missing = m.toolCalls.filter(c => !answered.has(c.id))
      .map(c => ({ role: 'tool', toolCallId: c.id, name: c.name, content: 'Error: Stopped by the user before this tool ran.', summary: 'stopped' }));
    if (missing.length) { messages.splice(end, 0, ...missing); added += missing.length; index = end + missing.length - 1; }
  }
  return added;
}
export function freezeHistory(messages, keepTurns = 2, threshold = COMPACT_AT) {
  let seen = 0; let cutoff = 0;
  for (let index = messages.length - 1; index >= 0; index--) {
    if (messages[index].role === 'user') { seen++; if (seen === keepTurns) { cutoff = index; break; } }
  }
  const old = messages.slice(0, cutoff).filter(m => m.role === 'tool' && !m.compacted && m.content.length > 1500);
  if (!old.length || old.reduce((sum, m) => sum + m.content.length, 0) < threshold) return false;
  for (const m of old) {
    m.content = `${m.content.slice(0, 600)}\n…(older tool output shortened to save tokens — call the tool again if you need it)`;
    m.compacted = true;
  }
  return true;
}
// Provider usage fields differ; this keeps { input, cached, written, output } (input = all prompt tokens).
export function normalizeUsage(u = {}) {
  if ('input_tokens' in u || 'cache_read_input_tokens' in u) {
    const cached = u.cache_read_input_tokens || 0; const written = u.cache_creation_input_tokens || 0;
    return { input: (u.input_tokens || 0) + cached + written, cached, written, output: u.output_tokens || 0 };
  }
  const cached = u.prompt_tokens_details?.cached_tokens ?? u.prompt_cache_hit_tokens ?? 0;
  return { input: u.prompt_tokens || 0, cached, written: 0, output: u.completion_tokens || 0 };
}
function addUsage(total, step) {
  if (!total) return { ...step, steps: 1 };
  return { input: total.input + step.input, cached: total.cached + step.cached, written: total.written + step.written, output: total.output + step.output, steps: total.steps + 1 };
}

// Roblox errors start with the script locations of Studio's own tools ("sabuiltin_Assistant.rbxm…ExecuteLuauTool:126: …");
// drop them so the real reason is what the user sees first.
export function cleanError(message) {
  let text = String(message).trim();
  for (let i = 0; i < 6; i++) {
    const next = text.replace(/^(?:Runtime error:\s*)?[\w.\[\]"'@/\\ -]{3,200}?:\d+:\s*/, '');
    if (next === text || !next.trim()) break;
    text = next;
  }
  return text.replace(/\s+/g, ' ').trim() || String(message).trim();
}
function diffStats(args = {}) {
  try {
    if (!['update_script', 'create_instance', 'update_document'].includes(args.kind)) return null;
    const { added, removed } = changeDiff({ kind: args.kind, expectedSource: args.expectedSource, source: args.source });
    return { added, removed };
  } catch { return null; }
}
function summarize(call, content, failed, mode = 'review', diff = null) {
  const a = call.args || {};
  const target = call.name === 'delegate' ? `${a.agent || 'sub-agent'}: ${String(a.task || '').replace(/\s+/g, ' ').slice(0, 100)}`
    : Array.isArray(a.path) ? a.path.join('/') : Array.isArray(a.parent) ? [...a.parent, a.name].join('/') : a.query || a.target || a.name || a.id || a.section || a.kind || '';
  if (failed) return `${target} — ${cleanError(content.slice(7)).slice(0, 220)}`;
  if (call.name === 'draw_flow') return `${a.board || 'flow'} → drawn on the Flow tab`;
  if (call.name === 'propose_change') return `${target || 'change'} → ${mode === 'direct' ? 'applied' : 'waiting for review in Changes'}${diff ? ` (${statLabel(diff)})` : ''}`;
  return String(target).slice(0, 160);
}
